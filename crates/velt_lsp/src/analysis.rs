//! One analysis run for an open document: load it (with its imports, open buffers overlaid) through
//! the [`ProgramLoader`], then run sema's IDE check (`velt_sema::ide::check_for_ide`) for the
//! editor queries. Sema's diagnostics are shown only when loading and parsing succeeded — the same
//! "stop after the first failing stage" policy as `velt build`, so the editor shows exactly what the
//! compiler would — but its queries also answer on a document the parser had to recover. A
//! document in a package's `tsCompat` folders is then linted on the same modules
//! ([`crate::lint`]).

use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use velt_common::{give_up, Diagnostic, Diagnostics, FileId, SourceMap, Span};
use velt_sema::{ide, SourceModule};
use velt_syntax::ast;

use crate::{LoadedProgram, ProgramLoader};

/// Everything the request handlers need about one document's program.
pub struct Analysis {
    /// Every loaded file (the document, its imports, the prelude).
    pub sm: SourceMap,
    /// Parsed modules; `modules[root]` is the document.
    pub modules: Vec<SourceModule>,
    /// Index of the document's module.
    pub root: usize,
    /// Load, parse and sema diagnostics (all files).
    pub diagnostics: Diagnostics,
    /// Loading and parsing reported no error (so sema's diagnostics are shown).
    pub loaded_cleanly: bool,
    /// The load came to its end, with errors or not: `sm` has every file it read.
    pub loaded_whole: bool,
    /// Sema's query tables (also for programs with errors), unless sema could not run.
    pub ide: Option<ide::Analysis>,
    /// The lint findings in the document: TypeScript compatibility (in `tsCompat` folders) and
    /// the `perf/…` rules ([`crate::lint`]).
    pub lint: Vec<Diagnostic>,
    /// Doc comment lookups ([`crate::docs`]), filled on demand.
    pub docs: crate::docs::Cache,
    /// [`Analysis::linked`].
    pub links: OnceLock<HashSet<PathBuf>>,
}

/// `path` without links; of a file that isn't on disk its folder's.
pub fn resolved(path: &Path) -> Option<PathBuf> {
    let folder = || Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?));
    path.canonicalize().ok().or_else(folder)
}

impl Analysis {
    /// The files that were read by another path than their own, through a link or spelled otherwise, by
    /// their own. Found once: it asks the disk for each file.
    pub fn linked(&self) -> &HashSet<PathBuf> {
        self.links.get_or_init(|| {
            let paths = self.sm.files().map(|(_, f)| &f.path);
            paths
                .filter_map(|p| resolved(p).filter(|real| real != p))
                .collect()
        })
    }

    /// The document's module.
    pub fn module(&self) -> &SourceModule {
        &self.modules[self.root]
    }

    /// The document's file.
    pub fn file(&self) -> FileId {
        self.module().file
    }

    /// The document's text as analyzed.
    pub fn text(&self) -> &str {
        self.sm.get(self.file()).text()
    }

    /// Source text of `span` (empty if out of range).
    pub fn snippet(&self, span: Span) -> &str {
        let src = self.sm.get(span.file).text();
        src.get(span.lo as usize..span.hi as usize).unwrap_or("")
    }

    /// Whether module `module` belongs to the standard library (prelude included).
    pub fn is_std(&self, module: usize) -> bool {
        self.modules.get(module).is_some_and(|m| m.is_std)
    }

    /// Index of the module with canonical path `path`.
    pub fn module_by_path(&self, path: &str) -> Option<usize> {
        self.modules.iter().position(|m| m.path == path)
    }
}

/// Analyze the document at `path` whose current text is `overlay[path]`; `ts_folders` caches the
/// packages' `tsCompat` folders across analyses. A std module the check demands that can't be
/// served in the middle of it (the TLS client and server) is loaded up front for a check again,
/// as `velt check` does.
pub fn analyze(
    loader: &dyn ProgramLoader,
    path: &Path,
    overlay: &HashMap<PathBuf, String>,
    ts_folders: &mut crate::lint::FolderCache,
) -> Analysis {
    let mut analysis = check(loader, path, overlay);
    let linted = isolated(|| crate::lint::findings(&analysis, path, overlay, ts_folders));
    // A crash in the lint costs its findings, not the document's analysis.
    analysis.lint = linted.unwrap_or_default();
    // Here, not on the thread that hears of the first change.
    analysis.linked();
    analysis
}

/// [`analyze`] without the lint.
pub fn check(
    loader: &dyn ProgramLoader,
    path: &Path,
    overlay: &HashMap<PathBuf, String>,
) -> Analysis {
    // The prelude's modules loaded on use (std/prelude/on_use.velt), for their completions.
    let on_use = [
        velt_common::std_module!(prelude_bits),
        velt_common::std_module!(prelude_int_arith_wide),
    ];
    let mut preload: Vec<String> = on_use.iter().map(|m| m.to_string()).collect();
    loop {
        let (mut analysis, refused) = analyze_once(loader, path, overlay, &preload);
        let fresh: Vec<String> = (refused.into_iter())
            .filter(|p| !preload.contains(p))
            .collect();
        if fresh.is_empty() {
            let file = analysis.modules.get(analysis.root).map(|m| m.file);
            let here = |d: &Diagnostic| d.labels.first().map(|l| l.span.file) == file;
            if (analysis.diagnostics.iter()).any(|d| d.is_error() && here(d)) {
                let (sm, modules) = (&analysis.sm, &analysis.modules);
                let about = loader.about_errors(path, sm, modules, analysis.root);
                analysis.diagnostics.splice(0..0, about);
            }
            return analysis;
        }
        preload.extend(fresh);
    }
}

/// `work`, whose internal error is its own; not one that was told to stop, which ends the analysis.
fn isolated<T>(work: impl FnOnce() -> T) -> std::thread::Result<T> {
    let done = catch_unwind(AssertUnwindSafe(work));
    match done {
        Err(panic) if give_up::is_given_up(&*panic) => resume_unwind(panic),
        done => done,
    }
}

/// One load and check of [`analyze`], with `preload` up front: the analysis, and the std modules
/// the check demanded that could not be served in place.
fn analyze_once(
    loader: &dyn ProgramLoader,
    path: &Path,
    overlay: &HashMap<PathBuf, String>,
    preload: &[String],
) -> (Analysis, Vec<String>) {
    let mut sm = SourceMap::new();
    let mut diagnostics = vec![];
    let loaded =
        isolated(|| loader.load_preloaded(path, overlay, preload, &mut sm, &mut diagnostics));
    let loaded = match loaded {
        Ok(Ok(loaded)) => loaded,
        Ok(Err(msg)) => return (standalone(path, overlay, msg), vec![]),
        Err(_) => {
            return (
                standalone(path, overlay, "internal error while loading".into()),
                vec![],
            )
        }
    };
    let LoadedProgram {
        modules,
        root,
        more,
    } = loaded;
    let loaded_cleanly = !diagnostics.iter().any(Diagnostic::is_error);
    let mut analysis = Analysis {
        sm,
        modules,
        root,
        diagnostics,
        loaded_cleanly,
        loaded_whole: true,
        ide: None,
        lint: vec![],
        docs: Default::default(),
        links: Default::default(),
    };
    let refused = run_sema(
        &mut analysis,
        more.map(|state| (loader, path, overlay, state)),
    );
    (analysis, refused)
}

/// A loader that goes on during the check ([`ProgramLoader::load_more`]), with the document, the
/// open files and what its load left.
type MoreLoads<'a> = (
    &'a dyn ProgramLoader,
    &'a Path,
    &'a HashMap<PathBuf, String>,
    Box<dyn std::any::Any + Send>,
);

/// The check of `analysis`'s modules; the std modules it demanded that could not be served in
/// place (after the first, nothing more is served: the check is done again).
fn run_sema(analysis: &mut Analysis, more: Option<MoreLoads>) -> Vec<String> {
    let loaded_cleanly = analysis.loaded_cleanly;
    let has_more = more.is_some();
    let base = std::mem::take(&mut analysis.modules);
    let refused = std::sync::Mutex::new(Vec::<String>::new());
    let shared = std::sync::Mutex::new((&mut analysis.sm, more, vec![], vec![]));
    let serve = |demanded: &[String]| {
        let mut out = refused.lock().ok()?;
        // A refusal stops the check (velt_sema `StdLoads::refused`): it is thrown away.
        let refusal = || velt_sema::StdBatch {
            refused: demanded.to_vec(),
            ..Default::default()
        };
        if !out.is_empty() {
            out.extend(demanded.iter().cloned());
            return Some(refusal());
        }
        let mut guard = shared.lock().ok()?;
        let (sm, more, added, diags) = &mut *guard;
        let (loader, path, overlay, state) = more.as_mut()?;
        let batch = loader.load_more(path, overlay, &mut **state, &base, demanded, sm, diags)?;
        if !batch.refused.is_empty() {
            out.extend(demanded.iter().cloned());
            return Some(refusal());
        }
        added.extend(batch.modules.iter().map(copy_module));
        Some(batch)
    };
    let root = analysis.root;
    let checked = isolated(|| {
        let load: Option<&velt_sema::LoadFn> = has_more.then_some(&serve);
        ide::check_for_ide(&base, root, load)
    });
    let (added, load_diags) = match shared.into_inner() {
        Ok((_, _, added, diags)) => (added, diags),
        Err(poisoned) => {
            let (_, _, added, diags) = poisoned.into_inner();
            (added, diags)
        }
    };
    analysis.modules = base;
    // The check's module indices count them, after the rest.
    analysis.modules.extend(added);
    analysis.diagnostics.extend::<Diagnostics>(load_diags);
    match checked {
        Ok(ide) => {
            // Refused after it was served: checked again with it up front, as a refusal.
            if let Ok(mut out) = refused.lock() {
                out.extend(ide.late_refused().iter().cloned());
            }
            if loaded_cleanly {
                analysis
                    .diagnostics
                    .extend(ide.diagnostics().iter().cloned());
            }
            analysis.ide = Some(ide);
        }
        Err(_) if !loaded_cleanly => {
            velt_common::ice::take();
        }
        Err(_) => {
            // At the innermost statement of the document it was checking.
            let file = analysis.file();
            let places = velt_common::ice::take();
            let mut here = places.iter().map(|p| p.span).filter(|s| s.file == file);
            let span = here.find(|s| *s != Span::DUMMY);
            let span = span.unwrap_or(Span::new(file, 0, 0));
            let msg = "internal compiler error in semantic analysis (please report it)";
            analysis.diagnostics.push(Diagnostic::error(msg, span));
        }
    }
    refused.into_inner().unwrap_or_default()
}

fn copy_module(m: &SourceModule) -> SourceModule {
    SourceModule {
        path: m.path.clone(),
        is_std: m.is_std,
        package: m.package.clone(),
        worker_class: m.worker_class,
        extra: m.extra,
        file: m.file,
        ast: m.ast.clone(),
        imports: m.imports.clone(),
        jsx_runtime: m.jsx_runtime.clone(),
        lazy_bodies: m.lazy_bodies.clone(),
    }
}

/// Fallback when the loader cannot even read the document: parse the buffer alone so that
/// symbols and formatting keep working, and report why the program could not be loaded.
fn standalone(path: &Path, overlay: &HashMap<PathBuf, String>, msg: String) -> Analysis {
    let mut alone = parsed(path, overlay.get(path).map_or("", |text| text));
    let at = Span::new(alone.file(), 0, 0);
    alone.diagnostics.push(Diagnostic::error(msg, at));
    alone
}

/// The document at `path` with the text `src` alone, parsed: with its grammar errors, unchecked.
pub fn parsed(path: &Path, src: &str) -> Analysis {
    let mut sm = SourceMap::new();
    let file = sm.add(path, src);
    let (ast, diagnostics) = parse(path, file, sm.get(file).text());
    let module = SourceModule {
        path: "main".into(),
        is_std: false,
        package: None,
        worker_class: Default::default(),
        extra: false,
        file,
        ast: ast.into(),
        imports: Default::default(),
        jsx_runtime: None,
        lazy_bodies: Default::default(),
    };
    Analysis {
        sm,
        modules: vec![module],
        root: 0,
        diagnostics,
        loaded_cleanly: false,
        loaded_whole: false,
        ide: None,
        lint: vec![],
        docs: Default::default(),
        links: Default::default(),
    }
}

/// The file at `path` parsed as a program's load does it.
pub(crate) fn parse(path: &Path, file: FileId, src: &str) -> (ast::Module, Diagnostics) {
    let opts = vpm::sources::parse_options(path);
    let parsed = catch_unwind(|| {
        let parsed = velt_syntax::parse_with(file, src, &opts);
        (parsed.module, parsed.diags)
    });
    parsed.unwrap_or_else(|_| {
        let empty = ast::Module {
            items: vec![],
            span: Span::new(file, 0, 0),
            jsx_import_source: None,
            typescript: false,
            value_catches: vec![],
            fn_names: vec![],
        };
        let d = Diagnostic::error("internal error in the parser", Span::new(file, 0, 0));
        (empty, vec![d])
    })
}
