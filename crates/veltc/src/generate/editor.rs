//! The source generators' diagnostics for the editor (`velt lsp`): its own check
//! (`velt_sema::ide::check_for_ide`) runs no generator, so what they report (`JSON.parse`'s
//! "cannot decode", a generator that fails or writes code that does not compile) comes from a
//! check of the same program with them, as `velt check` runs it, in the background
//! ([`velt_lsp::ProgramLoader::slow_diagnostics`]). The generator caches make that cheap once
//! warm: the output of a run is cached by its input, and the code a check used is offered to
//! the next one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use velt_common::{Diagnostics, FileId, SourceMap};
use velt_sema::{CheckOptions, SourceModule};

use crate::driver::{BuildOptions, CheckScope, Session, StdLoad};

/// A copy of a program the editor loaded, to check on another thread.
pub(crate) struct Program {
    /// The source map's files, in order (so the program's file ids are the same).
    files: Vec<(PathBuf, String)>,
    modules: Vec<SourceModule>,
    root: usize,
    packages: Option<Arc<vpm::PackageGraph>>,
}

impl Program {
    /// A copy of `modules` (loaded into `sm`, `modules[root]` the document), or `None` when no
    /// module of it declares a generated function (nothing can need a generator).
    pub(crate) fn copy(
        sm: &SourceMap,
        modules: &[SourceModule],
        root: usize,
        packages: Option<Arc<vpm::PackageGraph>>,
    ) -> Option<Program> {
        if !modules.iter().any(super::declares_generated) {
            return None;
        }
        let files = (sm.files())
            .map(|(_, f)| (f.path.clone(), f.text().to_string()))
            .collect();
        Some(Program {
            files,
            modules: modules.iter().map(super::copy_module).collect(),
            root,
            packages,
        })
    }

    /// Check the program with its generators: the errors they gave. Their spans index the
    /// files of the source map the program was copied from, or files added after them (the
    /// generated modules). With them what the generators' build read, where all the code the program
    /// asks for was generated and nothing is wrong ([`super::clean`]).
    pub(crate) fn generator_diagnostics(self) -> (Diagnostics, Option<Vec<String>>) {
        // The program again: a check asks for std modules while it runs, which its load goes on to
        // serve, and generated code may use globals nothing else does.
        let own = self.modules.iter().filter(|m| !m.is_std);
        let overlay: HashMap<PathBuf, String> = own
            .filter_map(|m| self.files.get(m.file.0 as usize).cloned())
            .collect();
        let file = (self.files[self.modules[self.root].file.0 as usize].0).clone();
        let packages = self.packages.as_deref();
        // As `velt check <file>` checks it: a library module needs no `main`.
        let opts = CheckOptions {
            require_main: false,
            check_only: true,
            ..CheckOptions::default()
        };
        let build = BuildOptions {
            input: file.clone(),
            packages: self.packages.as_deref().cloned(),
            ..BuildOptions::default()
        };
        let scope = CheckScope {
            check_only: true,
            ..CheckScope::default()
        };
        let mut preload = vec![];
        loop {
            let mut sess = Session::new();
            let load = crate::commands::lsp::load_options(&file, &overlay, packages, &preload);
            let (sm, diags) = (&mut sess.sm, &mut Diagnostics::default());
            let Ok(mut loaded) = velt_loader::load_program(sm, &file, load, diags) else {
                return (Diagnostics::default(), None);
            };
            sess.later_globals = loaded.later.clone();
            let std = (&mut loaded.state, &loaded.modules[..]);
            let mut more = StdLoad::new(std, false, (&build, &scope), (None, None));
            let (modules, root) = (&loaded.modules, loaded.root);
            let checked = super::check(&mut sess, modules, root, opts, packages, Some(&mut more));
            // What could not be served meanwhile is loaded up front.
            let wanted = std::mem::take(&mut sess.globals_wanted);
            let fresh: Vec<String> = (wanted.into_iter())
                .chain(std::mem::take(&mut more.refused))
                .filter(|p| !preload.contains(p))
                .collect();
            drop(more);
            if fresh.is_empty() {
                self.renumber(&mut sess);
                // (No generator read anything where none is needed after all: plain data
                // from JSON, `velt_sema::generated`'s `plain_data`.)
                let clean = checked.is_some() && sess.generator_reports.is_empty();
                let read = sess.generator_inputs;
                return (sess.generator_reports, clean.then_some(read));
            }
            preload.extend(fresh);
        }
    }

    /// Gives the spans of the reports the numbers that the editor's files have.
    fn renumber(&self, sess: &mut Session) {
        let numbers: HashMap<&Path, u32> = (self.files.iter().zip(0..))
            .map(|((path, _), i)| (path.as_path(), i))
            .collect();
        let sm = &sess.sm;
        for label in sess
            .generator_reports
            .iter_mut()
            .flat_map(|d| &mut d.labels)
        {
            // (One it doesn't have is a generated module.)
            let known = numbers.get(sm.get(label.span.file).path.as_path());
            let after = self.files.len() as u32 + label.span.file.0;
            label.span.file = FileId(known.copied().unwrap_or(after));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The check with the generators asks for std modules that the program's load, and the editor's own
    /// check, had no use for.
    #[test]
    fn a_std_module_asked_for_meanwhile_is_served() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("main.velt");
        let src = "class Unit { static made = 1; size = 2; }
export function made(o: any): any { return o.constructor; }
export function age(text: string): number | undefined { return JSON.parse<{ age?: number }>(text).age; }
";
        let overlay = HashMap::from([(file.clone(), src.to_string())]);
        let load = crate::commands::lsp::load_options(&file, &overlay, None, &[]);
        let (mut sm, mut diags) = (SourceMap::new(), Diagnostics::default());
        let loaded = velt_loader::load_program(&mut sm, &file, load, &mut diags).expect("loads");
        let program = Program::copy(&sm, &loaded.modules, loaded.root, None).expect("asks");
        let (found, read) = program.generator_diagnostics();
        assert!(found.is_empty(), "{found:?}");
        assert!(read.is_some(), "the check ended with errors of its own");
    }
}
